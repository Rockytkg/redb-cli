// The shell and its renderer run synchronously on the editor thread.
use std::cell::Cell;

#[derive(Clone, Copy, clap::ValueEnum, PartialEq, Eq)]
pub enum Language {
    Zh,
    En,
}

thread_local! { static CURRENT: Cell<Language> = const { Cell::new(Language::Zh) }; }

impl Language {
    pub fn activate(self) {
        CURRENT.set(self);
    }
}

pub fn tr<'a>(zh: &'a str, en: &'a str) -> &'a str {
    match CURRENT.get() {
        Language::Zh => zh,
        Language::En => en,
    }
}

pub fn english() -> bool {
    CURRENT.get() == Language::En
}

macro_rules! local {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if crate::lang::english() {
            format!($en $(,$arg)*)
        } else {
            format!($zh $(,$arg)*)
        }
    };
}
