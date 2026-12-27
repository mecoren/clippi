//! 帧间隔采样：AC-12「主列表滚动帧率不低于改造前」的量测钩子。
//!
//! 只有环境变量 `CLIPPI_FRAME_TRACE` 指向一个可写文件路径时才工作；
//! 其余时候 `tick` 只查一次缓存的环境变量就返回，不影响正常渲染。
//!
//! 采样方式：每帧记录与上一帧的间隔，按 120 帧一组把 `n / avg / p95 / max`
//! 追加到文件（行格式固定，便于脚本解析）。采样期间默认主动请求下一帧，让
//! 空闲状态也以显示器刷新率出帧，滚动时的掉帧才会体现在统计里；设置
//! `CLIPPI_FRAME_TRACE_PASSIVE=1` 可关闭主动请求，用于测真实空闲 CPU 与
//! 是否仍在连续出帧。

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{div, Context, IntoElement, Render, Window};

/// 每组统计的帧数。
const BATCH: u32 = 120;
/// 超过这个间隔视为"停顿"（例如窗口隐藏后重新出帧），不参与统计。
const MAX_GAP: Duration = Duration::from_millis(250);

/// 一次采样窗口内构建过的卡片元素数，由 `ClipboardCard::render` 递增。
static CARDS_RENDERED: AtomicU64 = AtomicU64::new(0);
/// 最近一次 `set_items()` 的耗时（微秒）与处理行数。
static LAST_SET_ITEMS_US: AtomicU64 = AtomicU64::new(0);
static LAST_SET_ITEMS_ROWS: AtomicU64 = AtomicU64::new(0);

/// 记录构建了一张卡片元素：采样窗口结束时随帧统计一起落盘。
/// 未开启 `CLIPPI_FRAME_TRACE` 时只做一次原子递增，代价可忽略。
pub fn record_card_render() {
    CARDS_RENDERED.fetch_add(1, Ordering::Relaxed);
}

/// 记录一次列表刷新（`set_items`）的成本。
pub fn record_set_items(elapsed: Duration, rows: usize) {
    LAST_SET_ITEMS_US.store(elapsed.as_micros() as u64, Ordering::Relaxed);
    LAST_SET_ITEMS_ROWS.store(rows as u64, Ordering::Relaxed);
}

struct Sample {
    file: std::fs::File,
    last: Option<Instant>,
    frames: u32,
    /// 1 ms 一格的直方图：索引 = 间隔毫秒数（上限 [`MAX_GAP`]）。
    buckets: [u32; 256],
    max_ms: f64,
    /// 采样期间是否主动请求下一帧；被动模式只记录自然出帧。
    force_frames: bool,
}

fn passive_mode(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        )
    })
}

impl Sample {
    fn record(&mut self, now: Instant) {
        let Some(last) = self.last.replace(now) else {
            return;
        };
        let gap = now.duration_since(last);
        if gap > MAX_GAP {
            return;
        }
        let ms = gap.as_secs_f64() * 1000.;
        self.max_ms = self.max_ms.max(ms);
        self.buckets[(ms as usize).min(255)] += 1;
        self.frames += 1;
        if self.frames >= BATCH {
            self.flush();
        }
    }

    fn flush(&mut self) {
        let Some(stats) = summarize(&self.buckets, self.max_ms) else {
            self.reset();
            return;
        };
        let facts = super::clipboard_card::take_card_facts_counters();
        let _ = writeln!(
            self.file,
            "n={} avg={:.2} p95={} max={:.2} cards={} facts_hit={} facts_miss={} set_us={} set_rows={}",
            stats.count,
            stats.avg_ms,
            stats.p95_ms,
            stats.max_ms,
            CARDS_RENDERED.swap(0, Ordering::Relaxed),
            facts.0,
            facts.1,
            LAST_SET_ITEMS_US.load(Ordering::Relaxed),
            LAST_SET_ITEMS_ROWS.load(Ordering::Relaxed),
        );
        let _ = self.file.flush();
        self.reset();
    }

    fn reset(&mut self) {
        self.frames = 0;
        self.buckets = [0; 256];
        self.max_ms = 0.;
    }
}

/// 一组帧间隔的统计结果。
struct Stats {
    count: u32,
    avg_ms: f64,
    p95_ms: usize,
    max_ms: f64,
}

/// 由直方图算出均值与 p95；没有任何样本时返回 `None`。
///
/// p95 取累计到 95% 的那个桶的上界（桶宽 1 ms），误差 ≤ 1 ms，
/// 足够做改造前后的对比，不必保留全部原始样本。
fn summarize(buckets: &[u32; 256], max_ms: f64) -> Option<Stats> {
    let count: u32 = buckets.iter().sum();
    if count == 0 {
        return None;
    }
    let mut sum = 0f64;
    for (index, hits) in buckets.iter().enumerate() {
        sum += index as f64 * *hits as f64;
    }
    let target = (count as f64 * 0.95).ceil() as u32;
    let mut seen = 0u32;
    let mut p95 = 0usize;
    for (index, hits) in buckets.iter().enumerate() {
        seen += *hits;
        if seen >= target {
            p95 = index + 1;
            break;
        }
    }
    Some(Stats {
        count,
        avg_ms: sum / count as f64,
        p95_ms: p95,
        max_ms,
    })
}

fn sample() -> Option<&'static Mutex<Sample>> {
    static SAMPLE: OnceLock<Option<Mutex<Sample>>> = OnceLock::new();
    SAMPLE
        .get_or_init(|| {
            let path = std::env::var("CLIPPI_FRAME_TRACE").ok()?;
            if path.is_empty() {
                return None;
            }
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()?;
            Some(Mutex::new(Sample {
                file,
                last: None,
                frames: 0,
                buckets: [0; 256],
                max_ms: 0.,
                force_frames: !passive_mode(
                    std::env::var("CLIPPI_FRAME_TRACE_PASSIVE").ok().as_deref(),
                ),
            }))
        })
        .as_ref()
}

/// 每帧调用一次；未开启时是一次 `OnceLock` 读取。
pub fn tick() {
    let Some(sample) = sample() else {
        return;
    };
    let mut sample = sample.lock().unwrap_or_else(|e| e.into_inner());
    sample.record(Instant::now());
}

/// 独立的帧驱动视图。
///
/// `Window::request_animation_frame` 在 gpui-fast 里会通知“当前正在渲染的
/// 视图”。若在 `RootView::render` 里调用，每帧都会把根视图标脏，保留模式
/// 无法复用任何卡片，量测本身就会破坏被量测对象。把请求放到这个零尺寸的
/// 子视图里，只有它自己逐帧重建，根视图与卡片保持保留。
pub struct FrameDriver;

impl Render for FrameDriver {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        tick();
        let force_frames = sample().is_some_and(|sample| {
            sample
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .force_frames
        });
        if force_frames && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        div()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buckets_with(pairs: &[(usize, u32)]) -> [u32; 256] {
        let mut buckets = [0u32; 256];
        for (index, hits) in pairs {
            buckets[*index] = *hits;
        }
        buckets
    }

    #[test]
    fn empty_histogram_has_no_stats() {
        assert!(summarize(&buckets_with(&[]), 0.).is_none());
    }

    #[test]
    fn average_and_p95_come_from_the_histogram() {
        // 90 帧 7 ms + 10 帧 20 ms：均值 = (630 + 200) / 100，p95 落在 20 ms 桶。
        let buckets = buckets_with(&[(7, 90), (20, 10)]);
        let stats = summarize(&buckets, 20.5).expect("stats");
        assert_eq!(stats.count, 100);
        assert!((stats.avg_ms - 8.3).abs() < 1e-6, "{}", stats.avg_ms);
        assert_eq!(stats.p95_ms, 21);
        assert!((stats.max_ms - 20.5).abs() < 1e-6);
    }

    #[test]
    fn passive_mode_only_accepts_explicit_truthy_values() {
        for value in [
            None,
            Some(""),
            Some("0"),
            Some("false"),
            Some("off"),
            Some("no"),
        ] {
            assert!(!passive_mode(value), "{value:?}");
        }
        for value in [Some("1"), Some("true"), Some("ON"), Some(" yes ")] {
            assert!(passive_mode(value), "{value:?}");
        }
    }

    #[test]
    fn p95_stays_inside_the_majority_bucket_when_it_covers_95_percent() {
        // 96 帧 16 ms + 4 帧 40 ms：95% 的累计仍在 16 ms 桶内。
        let buckets = buckets_with(&[(16, 96), (40, 4)]);
        let stats = summarize(&buckets, 40.).expect("stats");
        assert_eq!(stats.p95_ms, 17);
    }
}
