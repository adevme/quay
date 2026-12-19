use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, opaque, pin, progress_bar, row, scrollable, space, text,
};
use iced::{Center, Element, Fill, Point, Rectangle, Size, Vector, mouse, window};

use crate::{Message, Msg, STATUS_H, display_name, fsops, hline, plural, self_msg, style};

const PANEL_W: f32 = 480.0;
const HEAD_H: f32 = 48.0;
const CARD_H: f32 = 154.0;
const MARGIN: f32 = 12.0;
const SHOW_AFTER: Duration = Duration::from_millis(500);
const LINGER: Duration = Duration::from_millis(1500);
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const SAMPLES: usize = 6;

#[derive(Default)]
struct Meter {
    samples: VecDeque<(Instant, u64)>,
    speed: Option<f64>,
}

impl Meter {
    fn sample(&mut self, now: Instant, written: u64) {
        if let Some((last, _)) = self.samples.back()
            && now.duration_since(*last) < SAMPLE_EVERY
        {
            return;
        }
        self.samples.push_back((now, written));
        if self.samples.len() > SAMPLES {
            self.samples.pop_front();
        }
        let (first, start) = self.samples[0];
        let secs = now.duration_since(first).as_secs_f64();
        if secs > 0.0 {
            self.speed = Some(written.saturating_sub(start) as f64 / secs);
        }
    }

    fn label(&self, remaining: u64) -> String {
        match self.speed {
            None => String::new(),
            Some(s) if s < 1.0 => "0 B/s".into(),
            Some(s) => format!(
                "{}/s · {}",
                fsops::human_size(s as u64),
                time_left((remaining as f64 / s).ceil() as u64)
            ),
        }
    }
}

pub struct Job {
    pub id: u64,
    pub cut: bool,
    pub count: usize,
    pub progress: Arc<fsops::Progress>,
    win: window::Id,
    what: String,
    from: PathBuf,
    to: PathBuf,
    started: Instant,
    shown: bool,
    ended: Option<(Instant, Result<String, String>)>,
    meter: Meter,
}

impl Job {
    pub fn new(id: u64, win: window::Id, srcs: &[PathBuf], dest: &Path, cut: bool) -> Self {
        let first = srcs.first();
        Self {
            id,
            cut,
            count: srcs.len(),
            progress: Arc::default(),
            win,
            what: match srcs {
                [one] => format!("\"{}\"", display_name(one)),
                _ => format!("{} items", srcs.len()),
            },
            from: first
                .and_then(|p| p.parent())
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            to: dest.to_path_buf(),
            started: Instant::now(),
            shown: false,
            ended: None,
            meter: Meter::default(),
        }
    }

    pub fn running(&self) -> bool {
        self.shown && self.ended.is_none()
    }

    fn failed(&self) -> bool {
        matches!(&self.ended, Some((_, Err(e))) if e != "Cancelled")
    }

    fn current(&self) -> String {
        let p = self.progress.current.lock().unwrap();
        p.strip_prefix(&self.from)
            .unwrap_or(&p)
            .display()
            .to_string()
    }
}

#[derive(Default)]
pub struct Jobs {
    list: Vec<Job>,
    seq: u64,
}

impl Jobs {
    pub fn next_id(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    pub fn push(&mut self, job: Job) {
        self.list.push(job);
    }

    pub fn idle(&self) -> bool {
        self.list.iter().all(Job::failed)
    }

    pub fn failed(&self) -> usize {
        self.list.iter().filter(|j| j.failed()).count()
    }

    pub fn dismiss(&mut self, id: u64) {
        self.list.retain(|j| j.id != id || j.ended.is_none());
    }

    pub fn running(&self) -> impl Iterator<Item = &Job> {
        self.list.iter().filter(|j| j.running())
    }

    pub fn shown(&self) -> usize {
        self.list.iter().filter(|j| j.shown).count()
    }

    pub fn cancel(&self, id: u64) {
        if let Some(j) = self.list.iter().find(|j| j.id == id) {
            j.progress.cancel.store(true, Relaxed);
        }
    }

    pub fn finish(&mut self, id: u64, now: Instant, result: Result<String, String>) {
        self.list.retain(|j| j.id != id || j.shown);
        if let Some(j) = self.list.iter_mut().find(|j| j.id == id) {
            j.ended = Some((now, result));
        }
    }

    pub fn tick(&mut self, now: Instant) -> Vec<window::Id> {
        self.list.retain(|j| {
            j.failed()
                || j.ended
                    .as_ref()
                    .is_none_or(|(at, _)| now.duration_since(*at) < LINGER)
        });
        let mut open = Vec::new();
        for j in self.list.iter_mut().filter(|j| j.ended.is_none()) {
            if j.progress.counted.load(Relaxed) {
                j.meter.sample(now, j.progress.written.load(Relaxed));
            }
            if !j.shown && now.duration_since(j.started) >= SHOW_AFTER {
                j.shown = true;
                open.push(j.win);
            }
        }
        open
    }
}

pub struct Panel {
    at: Point,
    grab: Option<Vector>,
}

impl Panel {
    pub fn centered(n: usize, win: Size) -> Self {
        Self {
            at: Point::new(
                (win.width - PANEL_W) / 2.0,
                (win.height - height(n, win)) / 2.0,
            ),
            grab: None,
        }
    }

    fn bounds(&self, n: usize, win: Size) -> Rectangle {
        let h = height(n, win);
        Rectangle {
            x: self.at.x.clamp(0.0, (win.width - PANEL_W).max(0.0)),
            y: self.at.y.clamp(0.0, (win.height - STATUS_H - h).max(0.0)),
            width: PANEL_W,
            height: h,
        }
    }

    pub fn covers(&self, p: Point, n: usize, win: Size) -> bool {
        self.bounds(n, win).contains(p)
    }

    pub fn grab(&mut self, p: Point, n: usize, win: Size) {
        self.at = self.bounds(n, win).position();
        self.grab = Some(p - self.at);
    }

    pub fn drag(&mut self, p: Point) -> bool {
        if let Some(g) = self.grab {
            self.at = p - g;
        }
        self.grab.is_some()
    }

    pub fn release(&mut self) -> bool {
        self.grab.take().is_some()
    }
}

fn height(n: usize, win: Size) -> f32 {
    let cards = n.max(1) as f32 * CARD_H;
    HEAD_H + cards.min((win.height - STATUS_H - HEAD_H - MARGIN * 2.0).max(CARD_H))
}

pub fn view<'a>(id: window::Id, jobs: &'a Jobs, panel: &Panel, win: Size) -> Element<'a, Message> {
    let n = jobs.shown();
    let area = panel.bounds(n, win);
    let head = mouse_area(
        container(
            row![
                text(format!("{n} transfer{}", plural(n)))
                    .size(16)
                    .width(Fill),
                button(text("Hide").size(13))
                    .padding([5, 10])
                    .style(style::panel_button)
                    .on_press(self_msg(id, Msg::HideTransfers)),
            ]
            .align_y(Center),
        )
        .padding([0, 20])
        .height(HEAD_H)
        .align_y(Center),
    )
    .interaction(mouse::Interaction::Grab)
    .on_press(self_msg(id, Msg::GrabTransfers));
    let cards = column(jobs.list.iter().filter(|j| j.shown).map(card));
    let body = container(column![
        head,
        scrollable(cards).height(Fill).style(style::scroll)
    ])
    .width(area.width)
    .height(area.height)
    .style(style::panel);
    pin(opaque(body)).x(area.x).y(area.y).into()
}

fn card(j: &Job) -> Element<'_, Message> {
    let p = &j.progress;
    let counted = p.counted.load(Relaxed);
    let total = p.total.load(Relaxed);
    let done = p.done.load(Relaxed).min(total);
    let files_total = p.files_total.load(Relaxed);
    let files = p.files.load(Relaxed).min(files_total);
    let cancelling = p.cancel.load(Relaxed);
    let ok = matches!(&j.ended, Some((_, Ok(_))));
    let part = if ok {
        1.0
    } else if total > 0 {
        (done as f64 / total as f64) as f32
    } else {
        0.0
    };

    let verb = if j.cut { "Moving" } else { "Copying" };
    let percent = if counted {
        format!("{}%", (part * 100.0) as u32)
    } else {
        String::new()
    };
    let action: Element<'_, Message> = if j.failed() {
        button(text("Dismiss").size(13))
            .padding([5, 10])
            .style(style::panel_button)
            .on_press(Message::DismissJob(j.id))
            .into()
    } else if j.ended.is_some() {
        space().into()
    } else {
        button(text(if cancelling { "Cancelling" } else { "Cancel" }).size(13))
            .padding([5, 10])
            .style(style::panel_button)
            .on_press_maybe((!cancelling).then_some(Message::CancelJob(j.id)))
            .into()
    };
    let (amount, pace) = match &j.ended {
        Some((_, Ok(s))) => (text(s.clone()), String::new()),
        Some((_, Err(e))) => (text(elide(e, 64)).color(style::DANGER), String::new()),
        None if !counted => (text("Working out the size"), String::new()),
        None => (
            text(format!(
                "{} of {} · {} of {} file{}",
                fsops::human_size(done),
                fsops::human_size(total),
                crate::group(files as u64),
                crate::group(files_total as u64),
                plural(files_total)
            )),
            if cancelling {
                String::new()
            } else if done == total {
                "Finishing".into()
            } else {
                j.meter.label(total - done)
            },
        ),
    };

    column![
        hline(),
        container(
            column![
                row![
                    line(elide(&format!("{verb} {}", j.what), 44), 14.0),
                    text(percent).size(13),
                    action,
                ]
                .spacing(10)
                .height(26)
                .align_y(Center),
                column![
                    detail("From", j.from.display().to_string()),
                    detail("To", j.to.display().to_string()),
                    detail("File", j.current()),
                ]
                .spacing(3),
                progress_bar(0.0..=1.0, part)
                    .girth(6)
                    .style(style::panel_progress),
                row![
                    amount.size(12).wrapping(Wrapping::None).width(Fill),
                    text(pace)
                        .size(12)
                        .color(style::MUTED)
                        .wrapping(Wrapping::None),
                ]
                .spacing(10),
            ]
            .spacing(8),
        )
        .padding([10, 20])
    ]
    .height(CARD_H)
    .into()
}

fn line<'a>(s: String, size: f32) -> Element<'a, Message> {
    container(text(s).size(size).wrapping(Wrapping::None))
        .width(Fill)
        .clip(true)
        .into()
}

fn detail<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    row![
        text(label).size(12).color(style::MUTED).width(36),
        line(elide(&value, 58), 12.0)
    ]
    .spacing(8)
    .into()
}

fn elide(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let head = max / 3;
    let tail = max - head - 1;
    let mut out: String = s.chars().take(head).collect();
    out.push('…');
    out.extend(s.chars().skip(n - tail));
    out
}

fn time_left(secs: u64) -> String {
    match secs {
        0..60 => format!("{} sec left", secs.max(1)),
        60..=3540 => format!("{} min left", secs.div_ceil(60)),
        _ => {
            let secs = secs.max(3600);
            format!("{} hr {} min left", secs / 3600, secs % 3600 / 60)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: u64) -> Job {
        Job::new(
            id,
            window::Id::unique(),
            &["/a/one".into()],
            Path::new("/b"),
            false,
        )
    }

    #[test]
    fn speed_uses_recent_samples_only() {
        let mut m = Meter::default();
        let t = Instant::now();
        let mut written = 0;
        for s in 0..10 {
            m.sample(t + Duration::from_secs(s), written);
            written += 1000;
        }
        assert_eq!(m.speed, Some(1000.0));
        for s in 10..16 {
            m.sample(t + Duration::from_secs(s), 9000);
        }
        assert_eq!(m.speed, Some(0.0));
        assert_eq!(m.label(5000), "0 B/s");
    }

    #[test]
    fn samples_closer_than_a_second_are_ignored() {
        let mut m = Meter::default();
        let t = Instant::now();
        m.sample(t, 0);
        m.sample(t + Duration::from_millis(150), 1 << 30);
        assert_eq!(m.speed, None);
        m.sample(t + Duration::from_secs(2), 4096);
        assert_eq!(m.label(4096), "2.0 KB/s · 2 sec left");
    }

    #[test]
    fn time_left_reads_naturally() {
        assert_eq!(time_left(0), "1 sec left");
        assert_eq!(time_left(59), "59 sec left");
        assert_eq!(time_left(61), "2 min left");
        assert_eq!(time_left(3700), "1 hr 1 min left");
    }

    #[test]
    fn elide_keeps_both_ends() {
        assert_eq!(elide("short", 10), "short");
        let s = elide("/home/someone/a/very/long/way/down/file.txt", 20);
        assert_eq!(s.chars().count(), 20);
        assert!(s.starts_with("/home") && s.ends_with("file.txt"));
    }

    #[test]
    fn quick_jobs_never_show_and_slow_ones_linger() {
        let mut jobs = Jobs::default();
        let t = Instant::now();
        jobs.push(job(1));
        jobs.push(job(2));
        assert!(jobs.tick(t).is_empty());
        jobs.finish(1, t, Ok(String::new()));
        assert_eq!(jobs.list.len(), 1);

        let t = t + Duration::from_secs(1);
        assert_eq!(jobs.tick(t).len(), 1);
        assert!(jobs.tick(t).is_empty());
        assert_eq!(jobs.running().count(), 1);

        jobs.finish(2, t, Ok(String::new()));
        jobs.tick(t + Duration::from_secs(1));
        assert_eq!((jobs.shown(), jobs.running().count()), (1, 0));
        jobs.tick(t + Duration::from_secs(2));
        assert!(jobs.list.is_empty());
    }

    #[test]
    fn failed_jobs_stay_until_dismissed() {
        let mut jobs = Jobs::default();
        let t = Instant::now();
        for id in 1..=3 {
            jobs.push(job(id));
        }
        let t = t + Duration::from_secs(1);
        jobs.tick(t);
        jobs.finish(1, t, Err("one: Permission denied".into()));
        jobs.finish(2, t, Err("Cancelled".into()));
        jobs.dismiss(3);
        assert!(!jobs.idle());
        jobs.finish(3, t, Ok(String::new()));

        jobs.tick(t + Duration::from_secs(3600));
        assert_eq!((jobs.shown(), jobs.failed()), (1, 1));
        assert!(jobs.idle());
        jobs.dismiss(1);
        assert_eq!(jobs.shown(), 0);
    }

    #[test]
    fn time_left_rolls_over_to_an_hour() {
        assert_eq!(time_left(3540), "59 min left");
        assert_eq!(time_left(3541), "1 hr 0 min left");
        assert_eq!(time_left(3599), "1 hr 0 min left");
        assert_eq!(time_left(3600), "1 hr 0 min left");
    }

    #[test]
    fn cancel_only_touches_its_own_job() {
        let mut jobs = Jobs::default();
        jobs.push(job(1));
        jobs.push(job(2));
        jobs.cancel(2);
        let flags: Vec<bool> = jobs
            .list
            .iter()
            .map(|j| j.progress.cancel.load(Relaxed))
            .collect();
        assert_eq!(flags, [false, true]);
    }

    #[test]
    fn panel_stays_inside_the_window() {
        let win = Size::new(1100.0, 700.0);
        let mut p = Panel::centered(2, win);
        let b = p.bounds(2, win);
        p.grab(Point::new(b.x + 10.0, b.y + 10.0), 2, win);
        assert!(p.drag(Point::new(5000.0, 5000.0)));
        let b = p.bounds(2, win);
        assert_eq!((b.x + b.width, b.y + b.height), (1100.0, 700.0 - STATUS_H));
        assert!(p.release() && !p.release());
        assert!(!p.drag(Point::ORIGIN));
        assert!(height(50, win) < win.height);
    }
}
