use super::*;

/// Зависший драйвер: закрытие не кончается, а вызывающий уходит через `limit`.
#[test]
fn hung_close_does_not_hold_the_caller() {
    let (release, hung) = mpsc::channel::<()>();
    let (tx, finished) = mpsc::channel();
    let t = Instant::now();
    let closed = within(Duration::from_millis(50), move |done| {
        let _ = hung.recv();
        let _ = done.send(());
        tx.send(()).unwrap();
    });
    assert!(!closed);
    assert!(t.elapsed() >= Duration::from_millis(50) && t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    // работа не брошена: драйвер очнулся — она доделывается в своём потоке
    release.send(()).unwrap();
    finished.recv_timeout(Duration::from_secs(5)).expect("закрытие не доделалось в фоне");
}

/// Освобождение идёт с задержкой, но вызывающий её не ждёт: он уходит по `done`.
#[test]
fn caller_leaves_before_the_late_release() {
    let (release, later) = mpsc::channel::<()>();
    let (tx, finished) = mpsc::channel();
    let t = Instant::now();
    assert!(within(Duration::from_secs(30), move |done| {
        done.send(()).unwrap();
        later.recv().unwrap();
        tx.send(()).unwrap();
    }));
    assert!(t.elapsed() < Duration::from_secs(5), "ждали весь предел: {:?}", t.elapsed());
    assert!(finished.try_recv().is_err(), "освобождение ещё впереди");
    release.send(()).unwrap();
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
}
