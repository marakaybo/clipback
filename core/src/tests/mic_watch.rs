use super::*;

fn names(n: &[&str]) -> Vec<String> {
    n.iter().map(|s| s.to_string()).collect()
}

const OLD: &str = "Микрофон (fifine Microphone)";
const NEW: &str = "Микрофон (2- fifine Microphone)";

#[test]
fn plain_name_drops_only_windows_number() {
    assert_eq!(plain_name(NEW), OLD);
    assert_eq!(plain_name("Микрофон (12- USB Audio (rev 2))"), "Микрофон (USB Audio (rev 2))");
    assert_eq!(plain_name(OLD), OLD);
    // цифры в самом имени — не номер
    assert_eq!(plain_name("Line In (4-Mic Array)"), "Line In (4-Mic Array)");
    assert_eq!(plain_name("Микрофон (- x)"), "Микрофон (- x)");
    assert_eq!(plain_name("2- Микрофон"), "2- Микрофон");
    assert_eq!(plain_name(""), "");
}

#[test]
fn lost_mic_is_found_by_name_then_replaced_by_default() {
    let active = names(&["Микрофон (Realtek)", NEW]);
    assert_eq!(pick_mic(true, Some(OLD), &active), MicPick::Chosen, "выбранный на месте — только он");
    assert_eq!(pick_mic(false, Some(OLD), &active), MicPick::Renamed(1));
    // и обратно: выбран «2- fifine», а Windows вернула старое имя
    assert_eq!(pick_mic(false, Some(NEW), &names(&[OLD])), MicPick::Renamed(0));
    // точное совпадение важнее похожего
    assert_eq!(pick_mic(false, Some(OLD), &names(&[NEW, OLD])), MicPick::Renamed(1));
    assert_eq!(pick_mic(false, Some(OLD), &names(&["Микрофон (Realtek)"])), MicPick::Default);
    assert_eq!(pick_mic(false, Some(OLD), &[]), MicPick::Default);
    assert_eq!(pick_mic(false, None, &active), MicPick::Default);
    assert_eq!(pick_mic(false, Some(" "), &names(&[" "])), MicPick::Default);
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

#[test]
fn substitute_and_return_are_told_once() {
    let t = Instant::now();
    let mut w = MicWatch::new(t);
    w.opened(MicState::Ok, "A".into());
    assert_eq!(w.packet(t), Some((MicState::Ok, Some("A".into()))), "первое состояние сообщаем");
    assert_eq!(w.packet(t + secs(0.01)), None);
    // поток переоткрыли на том же микрофоне — молчим
    w.opened(MicState::Ok, "A".into());
    assert_eq!(w.packet(t + secs(3.0)), None);
    // выбранный выдернули, пишем другой; потом он вернулся
    w.opened(MicState::Substitute, "B".into());
    assert_eq!(w.packet(t + secs(5.0)), Some((MicState::Substitute, Some("B".into()))));
    w.opened(MicState::Ok, "A".into());
    assert_eq!(w.packet(t + secs(60.0)), Some((MicState::Ok, Some("A".into()))));
}

#[test]
fn no_microphone_at_all_is_missing_but_a_short_gap_is_not() {
    let t = Instant::now();
    let mut w = MicWatch::new(t);
    assert_eq!(w.idle(t + secs(9.0)), None);
    assert_eq!(w.idle(t + secs(10.0)), Some((MicState::Missing, None)), "микрофона нет с самого начала");
    assert_eq!(w.idle(t + secs(500.0)), None, "один раз");
    w.opened(MicState::Ok, "A".into());
    assert_eq!(w.idle(t + secs(501.0)), None, "открыт, но звука ещё нет");
    assert_eq!(w.packet(t + secs(502.0)), Some((MicState::Ok, Some("A".into()))));
    // переключение на другое устройство за пару секунд — не пропажа
    assert_eq!(w.idle(t + secs(505.0)), None);
    assert_eq!(w.packet(t + secs(505.5)), None);
}

#[test]
fn silence_is_not_a_fault() {
    let t = Instant::now();
    let mut w = MicWatch::new(t);
    w.opened(MicState::Ok, "A".into());
    w.packet(t);
    // час тишины: пакеты идут, между ними цикл чтения ждёт
    for i in 1..3600 {
        assert_eq!(w.packet(t + secs(f64::from(i))), None);
        assert_eq!(w.idle(t + secs(f64::from(i) + 0.5)), None);
    }
}
