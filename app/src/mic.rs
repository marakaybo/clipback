//! Микрофон в записи: ядро сообщает, что с ним (`Event::MicState`), здесь решаем, когда об этом
//! сказать поверх игры. Страница показывает состояние сразу, уведомление ждёт минуту: наушники
//! могли выключить ненадолго, и о каждой такой мелочи напоминать незачем.

use clipback_core::audio::MicState;
use serde::Serialize;
use std::time::Duration;

/// Сколько беда с микрофоном должна продержаться до уведомления.
pub const TELL_AFTER: Duration = Duration::from_secs(60);

/// Состояние для страницы: `{ state, name }`.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Mic {
    pub state: MicState,
    /// Микрофон, который пишется сейчас.
    pub name: Option<String>,
}

#[derive(Default)]
pub struct Watch {
    now: Option<Mic>,
    /// Номер отсчёта до уведомления: сменилось состояние — старый отсчёт недействителен.
    seq: u64,
    /// О чём уже сказали с тех пор, как микрофон последний раз был в порядке.
    told: Vec<MicState>,
}

impl Watch {
    pub fn now(&self) -> Option<&Mic> {
        self.now.as_ref()
    }

    /// Новое состояние от ядра. Вернёт номер отсчёта, если через `TELL_AFTER` нужно спросить `due`.
    pub fn set(&mut self, mic: Mic) -> Option<u64> {
        let same = self.now.as_ref().is_some_and(|m| m.state == mic.state);
        let state = mic.state;
        self.now = Some(mic);
        if state == MicState::Ok {
            self.told.clear();
        }
        if same {
            return None; // повтор: отсчёт уже идёт
        }
        self.seq += 1;
        (state != MicState::Ok && !self.told.contains(&state)).then_some(self.seq)
    }

    /// Захват остановлен — что с микрофоном, неизвестно. Сказанное помним: перезапуск записи
    /// микрофон не чинит, и повторять уведомление не нужно.
    pub fn stopped(&mut self) {
        self.now = None;
        self.seq += 1;
    }

    /// Отсчёт кончился. Беда та же — заголовок и строка уведомления.
    pub fn due(&mut self, seq: u64) -> Option<(&'static str, String)> {
        if seq != self.seq {
            return None;
        }
        let mic = self.now.as_ref()?;
        let text = match mic.state {
            MicState::Ok => return None,
            MicState::Substitute => {
                ("Микрофон не найден", mic.name.as_deref().map_or("Пишется другой".into(), |n| format!("Пишется «{}»", short(n))))
            }
            MicState::Missing => ("Голос не пишется", "Микрофон не отвечает".into()),
        };
        self.told.push(mic.state);
        Some(text)
    }
}

/// «Микрофон (fifine)» → «fifine»: в уведомлении мало места (так же, как `micShort` на странице).
fn short(name: &str) -> &str {
    ["Микрофон (", "Microphone ("]
        .iter()
        .find_map(|p| name.strip_prefix(p)?.strip_suffix(')'))
        .filter(|n| !n.is_empty())
        .unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mic(state: MicState, name: Option<&str>) -> Mic {
        Mic { state, name: name.map(String::from) }
    }

    #[test]
    fn tells_once_per_loss() {
        let mut w = Watch::default();
        assert_eq!(w.set(mic(MicState::Ok, Some("A"))), None);
        let seq = w.set(mic(MicState::Substitute, Some("Микрофон (USB Audio)"))).expect("отсчёт пошёл");
        assert_eq!(w.set(mic(MicState::Substitute, Some("Микрофон (USB Audio)"))), None, "повтор отсчёт не сбивает");
        assert_eq!(w.due(seq), Some(("Микрофон не найден", "Пишется «USB Audio»".into())));
        // запись перезапустилась, микрофона всё ещё нет — второй раз не говорим
        w.stopped();
        assert!(w.now().is_none());
        assert_eq!(w.set(mic(MicState::Substitute, None)), None);
        // пропал и запасной — голоса нет совсем, это уже другое
        let seq = w.set(mic(MicState::Missing, None)).expect("новая беда");
        assert_eq!(w.due(seq).unwrap().0, "Голос не пишется");
        // и обратно на запасной — об этом уже говорили
        assert_eq!(w.set(mic(MicState::Substitute, None)), None);
        // нашёлся и снова пропал — новая пропажа
        assert_eq!(w.set(mic(MicState::Ok, None)), None);
        assert!(w.set(mic(MicState::Substitute, None)).is_some());
    }

    #[test]
    fn short_loss_stays_quiet() {
        let mut w = Watch::default();
        let first = w.set(mic(MicState::Missing, None)).unwrap();
        w.set(mic(MicState::Ok, None));
        assert_eq!(w.due(first), None, "вернулся раньше, чем кончился отсчёт");
        let second = w.set(mic(MicState::Missing, None)).unwrap();
        assert_eq!(w.due(first), None, "старый отсчёт не говорит за новый");
        w.stopped();
        assert_eq!(w.due(second), None, "запись остановили — говорить не о чем");
    }

    #[test]
    fn page_gets_camel_case() {
        let json = serde_json::to_value(mic(MicState::Substitute, Some("A"))).unwrap();
        assert_eq!(json, serde_json::json!({ "state": "substitute", "name": "A" }));
    }

    #[test]
    fn names_are_shortened() {
        assert_eq!(short("Микрофон (fifine Microphone)"), "fifine Microphone");
        assert_eq!(short("Микрофон (2- USB (Pro))"), "2- USB (Pro)");
        assert_eq!(short("Микрофон ()"), "Микрофон ()");
        assert_eq!(short("Line In"), "Line In");
    }
}
