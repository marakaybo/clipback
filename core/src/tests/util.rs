use super::*;

#[test]
fn labels_from_window_titles() {
    assert_eq!(clip_label("Minecraft* 1.21.1 - Singleplayer").as_deref(), Some("Minecraft 1.21.1"));
    assert_eq!(clip_label("Battlefield™ 6").as_deref(), Some("Battlefield 6"));
    assert_eq!(clip_label("a:b/c\\d|e?f\"g<h>").as_deref(), Some("abcdefgh"));
    assert_eq!(clip_label("   ").as_deref(), None);
    assert_eq!(clip_label("Program Manager").as_deref(), None);
    assert_eq!(clip_label("Clipback").as_deref(), None);
    assert_eq!(clip_label(&"x".repeat(100)).unwrap().chars().count(), 40);
    assert_eq!(clip_label("name...").as_deref(), Some("name"));
}

#[test]
fn unique_paths_do_not_collide() {
    let dir = std::env::temp_dir().join("clipback-tests-unique");
    std::fs::create_dir_all(&dir).unwrap();
    let a = unique_path(&dir, "clip", "mp4");
    std::fs::write(&a, b"1").unwrap();
    let b = unique_path(&dir, "clip", "mp4");
    assert_ne!(a, b);
    assert!(b.to_string_lossy().ends_with("clip (2).mp4"));
    let _ = std::fs::remove_file(a);
}

#[test]
fn stamp_looks_like_a_date() {
    let s = file_stamp();
    assert_eq!(s.len(), 19);
    assert!(!s.contains(':'));
}

#[test]
fn game_folders_inside_clip_folder() {
    let out = std::path::Path::new(r"G:\Clips");
    assert_eq!(clip_dir(out, Some("Battlefield 6"), true), out.join("Battlefield 6"));
    assert_eq!(clip_dir(out, Some("Battlefield 6"), false), out);
    assert_eq!(clip_dir(out, None, true), out);
    assert_eq!(clip_dir(out, Some("  "), true), out);
    // из имени папки убираются запрещённые символы — никакого выхода за пределы папки клипов
    assert_eq!(clip_dir(out, Some(r"..\..\Windows"), true), out.join("....Windows"));
    assert_eq!(clip_dir(out, Some("a:b?."), true), out.join("ab"));
}

#[test]
fn maximized_window_with_caption_is_not_fullscreen() {
    assert!(plain_maximized(0x17CF_0000), "обычное развёрнутое окно");
    assert!(!plain_maximized(0x16CF_0000), "окно с заголовком, но не развёрнутое");
    assert!(!plain_maximized(0x9700_0000), "игра без рамки, созданная поверх развёрнутого окна");
    assert!(!plain_maximized(0x9400_0000), "WS_POPUP — обычный полноэкранный режим");
}

#[test]
fn periodic_log_lines_come_on_change_and_hourly() {
    const HOUR: Duration = Duration::from_secs(3600);
    let t = Instant::now();
    // сутки проверок раз в 5 минут; с 10-го по 15-й час микрофон не работает
    let mut pace = LogPace::default();
    let lines = (0..24 * 12)
        .filter(|i| pace.due((120..180).contains(i), t + Duration::from_secs(300) * *i as u32, HOUR))
        .count();
    assert!((24..=28).contains(&lines), "строк за сутки: {lines} (раньше 288)");

    let mut pace = LogPace::default();
    let at = |m: u64| t + Duration::from_secs(m * 60);
    assert!(pace.due(false, at(0), HOUR), "первая сводка — сразу");
    assert!(!pace.due(false, at(5), HOUR));
    assert!(pace.due(true, at(10), HOUR), "стало плохо");
    assert!(!pace.due(true, at(15), HOUR));
    assert!(pace.due(true, at(70), HOUR), "всё ещё плохо — напоминание");
    assert!(pace.due(false, at(75), HOUR), "снова хорошо");
    assert!(pace.due(false, at(75), Duration::ZERO), "CLIPBACK_DIAG_SECS пишет всё");
}

#[test]
fn saves_within_one_second_get_different_names() {
    let t = || "2027-01-01 12-00-00".to_string();
    let mut n = FileNames::default();
    assert_eq!(n.at("Игра", t()), "Игра 2027-01-01 12-00-00");
    assert_eq!(n.at("Запись", t()), "Запись 2027-01-01 12-00-00");
    assert_eq!(n.at("Игра", t()), "Игра 2027-01-01 12-00-00 (2)");
    assert_eq!(n.at("Игра", t()), "Игра 2027-01-01 12-00-00 (3)");
    assert_eq!(n.at("Игра", "2027-01-01 12-00-01".into()), "Игра 2027-01-01 12-00-01");
}
