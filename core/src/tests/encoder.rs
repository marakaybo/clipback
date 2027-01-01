use super::*;
use std::sync::mpsc;

/// Зависший драйвер: закрытие не кончается, а вызывающий уходит через `limit`.
#[test]
fn hung_close_does_not_hold_the_caller() {
    let (release, hung) = mpsc::channel::<()>();
    let (tx, finished) = mpsc::channel();
    let t = Instant::now();
    let done = within(Duration::from_millis(50), move || {
        let _ = hung.recv();
        tx.send(()).unwrap();
    });
    assert!(!done);
    assert!(t.elapsed() >= Duration::from_millis(50) && t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    // работа не брошена: драйвер очнулся — она доделывается в своём потоке
    release.send(()).unwrap();
    finished.recv_timeout(Duration::from_secs(5)).expect("закрытие не доделалось в фоне");
}

#[test]
fn normal_close_is_waited_for_and_not_padded() {
    let (tx, rx) = mpsc::channel();
    let t = Instant::now();
    assert!(within(Duration::from_secs(30), move || tx.send(()).unwrap()));
    assert!(rx.try_recv().is_ok(), "к возврату работа уже сделана");
    assert!(t.elapsed() < Duration::from_secs(5), "ждали весь предел: {:?}", t.elapsed());
}
