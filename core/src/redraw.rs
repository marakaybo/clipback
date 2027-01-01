//! Что пересчитать перед подачей кадра кодировщику: нужна ли копия экрана с курсором и
//! нужно ли снова переводить картинку в NV12. Обе работы идут на 3D-движке видеокарты,
//! том же, что у игры, поэтому лишний раз их не делаем: пока игра прячет курсор, хватает
//! чистого кадра, а неизменившаяся картинка уже переведена.
//!
//! Здесь только решение, без обращений к видеокарте.

/// Какую картинку кодируем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// Чистая копия экрана.
    Clean,
    /// Копия экрана с нарисованным курсором.
    Composed,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub source: Source,
    /// Собрать копию с курсором заново (до перевода в NV12).
    pub compose: bool,
    /// Перевести картинку в NV12; false — подать прошлую ещё раз.
    pub convert: bool,
}

pub(crate) struct Redraw {
    /// Копия с курсором старше картинки экрана. Пока курсора нет, остаётся true: копию
    /// собираем в первом же кадре, где он появится, даже если новой картинки не было.
    composed_stale: bool,
    /// Картинка экрана новее последнего перевода в NV12.
    image_new: bool,
    /// Из чего сделан последний перевод.
    last: Option<Source>,
}

impl Redraw {
    /// Всё нужно сделать заново (начало записи, сменилось разрешение экрана).
    pub(crate) fn new() -> Self {
        Self { composed_stale: true, image_new: true, last: None }
    }

    /// Скопирована новая картинка экрана.
    pub(crate) fn image(&mut self) {
        self.composed_stale = true;
        self.image_new = true;
    }

    /// `cursor` — курсор рисуется и виден; `moved` — он сдвинулся или сменил форму.
    /// Движение спрятанного курсора картинку не меняет.
    pub(crate) fn plan(&self, cursor: bool, moved: bool) -> Plan {
        let source = if cursor { Source::Composed } else { Source::Clean };
        let compose = cursor && (self.composed_stale || moved);
        Plan { source, compose, convert: compose || self.image_new || self.last != Some(source) }
    }

    /// План выполнен.
    pub(crate) fn done(&mut self, p: &Plan) {
        if p.compose {
            self.composed_stale = false;
        }
        if p.convert {
            self.image_new = false;
            self.last = Some(p.source);
        }
    }
}

#[cfg(test)]
#[path = "tests/redraw.rs"]
mod tests;
