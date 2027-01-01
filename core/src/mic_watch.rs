//! Какой микрофон писать, если выбранный пропал, и что сообщить об этом наружу.
//!
//! Windows после переподключения может завести микрофон заново, с другим id и именем
//! «Микрофон (2- fifine Microphone)» вместо «Микрофон (fifine Microphone)». Старый id при
//! этом остаётся в списке, но не открывается: однажды из-за этого неделю не писался голос.
//! Здесь только решения, без обращений к Windows.

use std::sync::Arc;
use std::time::{Duration, Instant};

/// Что сейчас с микрофоном в записи. Тишина — не неисправность и состояния не меняет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MicState {
    /// Пишется выбранный микрофон (в том числе найденный заново под новым id) или, если
    /// не выбран никакой, — микрофон Windows по умолчанию.
    Ok,
    /// Выбранного нет — пишется микрофон по умолчанию. Вернётся выбранный — перейдём на него.
    Substitute,
    /// Ни от одного микрофона ничего не приходит: его нет или он не открывается.
    Missing,
}

/// Состояние и имя микрофона, который пишется (у `Missing` имени нет).
pub type MicReport = (MicState, Option<String>);
pub type MicNotify = Arc<dyn Fn(MicState, Option<String>) + Send + Sync>;

/// Что нужно знать о микрофоне кроме id.
#[derive(Clone, Default)]
pub struct MicLink {
    /// Имя выбранного микрофона — чтобы найти его, когда id пропал.
    pub name: Option<String>,
    /// Кому сообщать о смене состояния (из потока звука — должно отрабатывать сразу).
    pub notify: Option<MicNotify>,
}

/// Имя без номера, который Windows добавляет в начало скобок: «Микрофон (2- fifine)» -> «Микрофон (fifine)».
fn plain_name(name: &str) -> String {
    let name = name.trim();
    let Some((head, tail)) = name.split_once('(') else { return name.to_string() };
    let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    match tail[digits..].strip_prefix("- ") {
        Some(rest) if digits > 0 => format!("{head}({rest}"),
        _ => name.to_string(),
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum MicPick {
    Chosen,
    /// Тот же микрофон под другим id — номер в списке работающих.
    Renamed(usize),
    Default,
}

/// Какой микрофон писать вместо выбранного (или его самого, если он на месте).
/// `known` — имя выбранного, `active` — имена работающих микрофонов.
pub(crate) fn pick_mic(chosen_active: bool, known: Option<&str>, active: &[String]) -> MicPick {
    if chosen_active {
        return MicPick::Chosen;
    }
    let Some(known) = known.filter(|k| !k.trim().is_empty()) else { return MicPick::Default };
    let plain = plain_name(known);
    active
        .iter()
        .position(|n| n == known)
        .or_else(|| active.iter().position(|n| plain_name(n) == plain))
        .map_or(MicPick::Default, MicPick::Renamed)
}

/// Столько нет ни одного пакета — микрофона нет. Работающий микрофон присылает пакеты
/// всегда, даже если в них тишина.
const NO_PACKETS: Duration = Duration::from_secs(10);

/// Следит за состоянием микрофона: каждое изменение отдаёт один раз.
pub(crate) struct MicWatch {
    last_packet: Instant,
    /// Устройство открыто, но звук от него ещё не пришёл.
    opened: Option<(MicState, String)>,
    told: Option<MicReport>,
}

impl MicWatch {
    pub(crate) fn new(now: Instant) -> Self {
        Self { last_packet: now, opened: None, told: None }
    }

    /// Открыли устройство. Сообщим о нём, когда от него придёт звук.
    pub(crate) fn opened(&mut self, state: MicState, name: String) {
        self.opened = Some((state, name));
    }

    /// Пришёл пакет звука (хоть бы и с тишиной).
    pub(crate) fn packet(&mut self, now: Instant) -> Option<MicReport> {
        self.last_packet = now;
        let (state, name) = self.opened.take()?;
        self.tell((state, Some(name)))
    }

    /// Пакетов сейчас нет.
    pub(crate) fn idle(&mut self, now: Instant) -> Option<MicReport> {
        if now.duration_since(self.last_packet) < NO_PACKETS {
            return None;
        }
        self.tell((MicState::Missing, None))
    }

    fn tell(&mut self, r: MicReport) -> Option<MicReport> {
        if self.told.as_ref() == Some(&r) {
            return None;
        }
        self.told = Some(r.clone());
        Some(r)
    }
}

#[cfg(test)]
#[path = "tests/mic_watch.rs"]
mod tests;
