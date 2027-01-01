//! Сторож замершего захвата: когда пора перезапустить Desktop Duplication.
//!
//! Захват иногда «замирает» (полноэкранная игра, смена режима экрана): ошибок нет и новых
//! кадров тоже нет. Со стороны это выглядит так же, как неподвижная картинка — меню, пауза,
//! загрузка. Отличить можно только после перезапуска: у замершего захвата кадры пойдут
//! потоком, у неподвижной картинки придёт один кадр (его Windows отдаёт каждому новому
//! захвату) и снова тишина. Поэтому один-два кадра не считаются починкой, а перезапуски,
//! после которых поток не пошёл, повторяются всё реже.
//!
//! Здесь только решение, без обращений к Windows: время приходит снаружи.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Картинка стоит дольше — захват, возможно, замер.
const STILL: Duration = Duration::from_secs(3);
/// Захват ожил, если за `FLOW_WINDOW` пришло не меньше `FLOW_IMAGES` новых картинок.
/// (Часы или подсказка в меню дают одну-две.)
const FLOW_IMAGES: usize = 8;
const FLOW_WINDOW: Duration = Duration::from_secs(1);

pub(crate) struct FreezeWatch {
    last_image: Instant,
    last_restart: Option<Instant>,
    /// Перезапусков подряд, после которых поток кадров не пошёл.
    restarts: u32,
    /// Последняя картинка перед первым из них.
    still_since: Option<Instant>,
    /// Картинки после последнего перезапуска (не старше `FLOW_WINDOW`).
    recent: VecDeque<Instant>,
}

/// Захват ожил: сколько не было кадров и сколько раз его перезапускали.
#[derive(Debug, PartialEq)]
pub(crate) struct Recovered {
    pub gap: Duration,
    pub restarts: u32,
}

impl FreezeWatch {
    pub(crate) fn new(now: Instant) -> Self {
        Self { last_image: now, last_restart: None, restarts: 0, still_since: None, recent: VecDeque::new() }
    }

    /// Сколько стоит картинка.
    pub(crate) fn still(&self, now: Instant) -> Duration {
        now.duration_since(self.last_image)
    }

    /// Пауза после `restarts` бесполезных перезапусков: 3, 6, 12, 24, 48 с, дальше — 5 минут.
    fn pause(restarts: u32) -> Duration {
        Duration::from_secs(if restarts < 5 { 3 << restarts } else { 300 })
    }

    /// Пришла новая картинка. Some — кадры снова идут потоком (один раз на каждое оживание).
    pub(crate) fn image(&mut self, now: Instant) -> Option<Recovered> {
        let before = std::mem::replace(&mut self.last_image, now);
        if self.restarts == 0 {
            return None;
        }
        self.recent.push_back(now);
        while self.recent.front().is_some_and(|&t| now.duration_since(t) > FLOW_WINDOW) {
            self.recent.pop_front();
        }
        if self.recent.len() < FLOW_IMAGES {
            return None;
        }
        let gap = now.duration_since(self.still_since.unwrap_or(before));
        let restarts = self.restarts;
        *self = Self::new(now);
        Some(Recovered { gap, restarts })
    }

    /// Пора перезапустить захват? (Есть ли на экране игра, проверяет вызывающий.)
    /// Отсчёт — от прошлого перезапуска: картинка нового захвата сама обнуляет `still`.
    pub(crate) fn should_restart(&self, now: Instant) -> bool {
        self.still(now) > STILL && self.last_restart.is_none_or(|t| now.duration_since(t) > Self::pause(self.restarts))
    }

    /// Захват перезапущен. Возвращает, который это перезапуск подряд.
    pub(crate) fn restarted(&mut self, now: Instant) -> u32 {
        self.still_since.get_or_insert(self.last_image);
        self.last_restart = Some(now);
        self.restarts += 1;
        self.recent.clear();
        self.restarts
    }
}

#[cfg(test)]
#[path = "tests/freeze_watch.rs"]
mod tests;
