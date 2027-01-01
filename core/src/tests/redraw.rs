use super::*;

/// Модель видеокарты: что лежит в каждой текстуре. Картинка — номер, курсор — его место.
struct Gpu {
    r: Redraw,
    frame: u32,
    composed: Option<(u32, Option<u32>)>,
    nv12: Option<(u32, Option<u32>)>,
    copies: u32,
    converts: u32,
}

impl Gpu {
    fn new() -> Self {
        Self { r: Redraw::new(), frame: 0, composed: None, nv12: None, copies: 0, converts: 0 }
    }

    fn image(&mut self, n: u32) {
        self.frame = n;
        self.r.image();
    }

    /// Подать кадр; `cursor` — где виден курсор. Возвращает то, что увидит зритель.
    fn push(&mut self, cursor: Option<u32>, moved: bool) -> (u32, Option<u32>) {
        let p = self.r.plan(cursor.is_some(), moved);
        if p.compose {
            self.composed = Some((self.frame, cursor));
            self.copies += 1;
        }
        if p.convert {
            self.nv12 = match p.source {
                Source::Clean => Some((self.frame, None)),
                Source::Composed => self.composed,
            };
            self.converts += 1;
        }
        self.r.done(&p);
        self.nv12.expect("первый кадр всегда переводится")
    }
}

#[test]
fn hidden_cursor_needs_no_second_copy() {
    let mut g = Gpu::new();
    for n in 1..=30 {
        g.image(n);
        // игра прячет курсор, но мышь двигают
        assert_eq!(g.push(None, true), (n, None));
    }
    assert_eq!((g.copies, g.converts), (0, 30));
}

#[test]
fn unchanged_picture_is_converted_once() {
    let mut g = Gpu::new();
    g.image(1);
    for _ in 0..30 {
        assert_eq!(g.push(None, false), (1, None));
    }
    assert_eq!((g.copies, g.converts), (0, 1));
    // движение спрятанного курсора — не новая картинка
    assert_eq!(g.push(None, true), (1, None));
    assert_eq!(g.converts, 1);
    // с видимым курсором — так же
    for _ in 0..30 {
        assert_eq!(g.push(Some(5), false), (1, Some(5)));
    }
    assert_eq!((g.copies, g.converts), (1, 2));
}

#[test]
fn game_menu_shows_and_hides_cursor_without_stale_frame() {
    let mut g = Gpu::new();
    g.image(1);
    assert_eq!(g.push(Some(5), true), (1, Some(5)));
    // меню закрыли, игра идёт: копия с курсором устарела
    g.image(2);
    assert_eq!(g.push(None, true), (2, None));
    g.image(3);
    assert_eq!(g.push(None, false), (3, None));
    // меню открыли, а новой картинки ещё нет: курсор — на свежей картинке, а не на первой
    assert_eq!(g.push(Some(7), true), (3, Some(7)));
    // и даже если о движении мыши Windows не сказала
    g.image(4);
    assert_eq!(g.push(None, false), (4, None));
    assert_eq!(g.push(Some(7), false), (4, Some(7)));
    // курсор спрятали на неподвижной картинке — он исчезает сразу
    assert_eq!(g.push(None, true), (4, None));
}

#[test]
fn moving_cursor_redraws_still_picture() {
    let mut g = Gpu::new();
    g.image(1);
    for x in 0..10 {
        assert_eq!(g.push(Some(x), true), (1, Some(x)));
    }
    assert_eq!((g.copies, g.converts), (10, 10));
}

#[test]
fn skipped_plan_is_not_forgotten() {
    // кодировщик не взял кадр: план не выполнен, в следующий раз он тот же
    let mut r = Redraw::new();
    r.image();
    let p = r.plan(true, true);
    assert_eq!(p, r.plan(true, true));
    r.done(&p);
    assert_eq!(r.plan(true, false), Plan { source: Source::Composed, compose: false, convert: false });
}
