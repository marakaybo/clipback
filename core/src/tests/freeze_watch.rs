use super::*;
use crate::capture::Losses;

/// Что показывает экран в момент `t` (с от начала).
type Screen<'a> = &'a dyn Fn(f64) -> World;

#[derive(Clone, Copy, PartialEq)]
enum World {
    /// Игра рисует 30 кадров в секунду.
    Flow,
    /// Захват замер: кадры пойдут только после перезапуска.
    Frozen,
    /// На экране ничего не меняется.
    Still,
    /// Перерисовка в этом кадре (часы в меню).
    Repaint,
    /// Драйвер выводит игру мимо рабочего стола: после одного кадра захват отбирают.
    Stolen,
}

#[derive(Default)]
struct Outcome {
    restarts: Vec<f64>,
    recovered: Vec<(f64, u32)>,
    /// Когда `keeps_losing` впервые стало true (в приложении — «игра не записывается»).
    blocked_at: Option<f64>,
}

/// Цикл захвата без Windows: 30 кадров в секунду, решение сторожа раз в секунду.
fn run(secs: u32, screen: Screen) -> Outcome {
    let t0 = Instant::now();
    let mut w = FreezeWatch::new(t0);
    let mut losses = Losses::default();
    let mut out = Outcome::default();
    let mut thawed = false; // замерший захват перезапустили
    let mut first = true; // новый захват сразу отдаёт один кадр
    let mut open_at = Some(t0); // захват закрыт, откроется в этот момент (None — открыт)
    for i in 0..secs * 30 {
        let t = f64::from(i) / 30.0;
        let now = t0 + Duration::from_secs_f64(t);
        let world = screen(t);
        if world != World::Frozen {
            thawed = false;
        }
        if open_at.is_some_and(|at| now >= at) {
            open_at = None;
            first = true;
        }
        if open_at.is_none() {
            let image = first || matches!(world, World::Flow | World::Repaint) || (world == World::Frozen && thawed);
            if !first && world == World::Stolen {
                open_at = Some(now + losses.lost(now));
            } else if image {
                if let Some(r) = w.image(now) {
                    out.recovered.push((t, r.restarts));
                }
            }
            first = false;
        }
        if i % 30 == 0 {
            if open_at.is_none() && w.should_restart(now) {
                w.restarted(now);
                out.restarts.push(t);
                thawed = true;
                first = true;
            }
            if losses.keep_coming(now) {
                out.blocked_at.get_or_insert(t);
            }
        }
    }
    out
}

#[test]
fn frozen_game_recovers_and_next_freeze_is_fixed_as_fast() {
    // игра замерла на 10-й секунде; после перезапуска кадры идут, на 40-й — замерла снова
    let o = run(60, &|t| if (10.0..20.0).contains(&t) || t >= 40.0 { World::Frozen } else { World::Flow });
    assert_eq!(o.restarts.len(), 2, "{:?}", o.restarts);
    assert!(o.restarts[0] <= 15.0 && o.restarts[1] <= 45.0, "{:?}", o.restarts);
    assert_eq!(o.recovered.len(), 2);
    assert!(o.recovered.iter().all(|&(_, n)| n == 1));
    assert!(o.recovered[0].0 - o.restarts[0] < 1.0, "поток виден сразу");
    assert_eq!(o.blocked_at, None);
}

#[test]
fn still_picture_is_restarted_ever_less_often_and_never_blocked() {
    let o = run(1200, &|_| World::Still);
    // 3, 6, 12, 24, 48 с, дальше раз в 5 минут — раньше за это время было около 150
    let gaps: Vec<f64> = o.restarts.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.windows(2).all(|g| g[1] >= g[0]), "{gaps:?}");
    assert!(gaps.last().is_some_and(|&g| g >= 300.0), "{gaps:?}");
    assert!(o.restarts.len() <= 9, "{:?}", o.restarts);
    assert!(o.recovered.is_empty(), "один кадр нового захвата — не починка");
    assert_eq!(o.blocked_at, None, "перезапуски сторожа — не потери");
}

#[test]
fn rare_repaints_do_not_reset_the_pause() {
    // меню, где раз в 4,5 с обновляются часы или подсказка
    let o = run(1200, &|t| if (t * 30.0).round() as i64 % 135 == 0 { World::Repaint } else { World::Still });
    assert!(!o.restarts.is_empty() && o.restarts.len() <= 9, "{:?}", o.restarts);
    assert!(o.recovered.is_empty());
    assert_eq!(o.blocked_at, None);
}

#[test]
fn real_losses_still_report_blocked_game() {
    // ACCESS_LOST или INVALID_CALL после каждого кадра: Minecraft на NVIDIA во весь экран
    let o = run(60, &|t| if t < 5.0 { World::Flow } else { World::Stolen });
    assert!(o.blocked_at.is_some_and(|t| t <= 20.0), "{:?}", o.blocked_at);
    assert!(o.recovered.is_empty());
}

#[test]
fn recovery_reports_whole_gap() {
    let t = Instant::now();
    let at = |s: f64| t + Duration::from_secs_f64(s);
    let mut w = FreezeWatch::new(t);
    assert!(w.should_restart(at(4.0)));
    w.restarted(at(4.0));
    assert_eq!(w.image(at(4.1)), None);
    w.restarted(at(11.0));
    for i in 0..7 {
        assert_eq!(w.image(at(11.1 + f64::from(i) * 0.1)), None);
    }
    let r = w.image(at(11.8)).expect("восьмая картинка за секунду — поток");
    assert_eq!(r.restarts, 2);
    assert!((r.gap.as_secs_f64() - 11.8).abs() < 0.01, "{r:?}");
}
